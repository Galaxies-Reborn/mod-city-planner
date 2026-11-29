//! Client-local presentation assembled from the selected pre-CU retail archive.
use poc_client::snapshot::{disk::DiskVfs, native_archive, native_texture, native_world::PreparedNativeWorld};
use bevy::{
    asset::RenderAssetUsages,
    image::{CompressedImageFormats, ImageAddressMode, ImageSampler, ImageSamplerDescriptor},
    mesh::{Indices, PrimitiveTopology},
    prelude::*,
};
use city_planner_rules::frontier_city::{
    City, Facility, LOT_METRES, Zone,
    plan::{Building, BuildingKind, Footprint, Point, ROAD_HALF, RoadShape},
};
use std::{collections::BTreeMap, path::Path, sync::atomic::AtomicBool};

const DISTRICTS: [[&[&str]; 3]; 3] = [
    [
        &["object/building/player/shared_player_house_tatooine_small_style_01.iff",
          "object/building/player/shared_player_house_tatooine_small_style_02.iff",
          "object/building/tatooine/shared_filler_building_tatt_style01_01.iff",
          "object/building/tatooine/shared_filler_building_tatt_style01_05.iff"],
        &["object/building/player/shared_player_house_tatooine_medium_style_01.iff",
          "object/building/tatooine/shared_filler_building_block_64x16_style_01.iff",
          "object/building/tatooine/shared_filler_building_slave_quarters_style_01.iff"],
        &["object/building/player/shared_player_house_tatooine_large_style_01.iff",
          "object/building/player/shared_player_house_generic_large_style_01.iff",
          "object/building/player/shared_player_house_generic_large_style_02.iff",
          "object/building/player/shared_player_house_corellia_large_style_01.iff"],
    ],
    [
        &["object/building/tatooine/shared_bank_tatooine.iff",
          "object/building/tatooine/shared_merchant_tent_tato_s01.iff",
          "object/building/general/shared_merchant_tent_all_s01.iff",
          "object/building/corellia/shared_bank_corellia.iff"],
        &["object/building/tatooine/shared_cantina_tatooine.iff",
          "object/building/tatooine/shared_hotel_tatooine_style_01.iff",
          "object/building/corellia/shared_hotel_corellia.iff"],
        &["object/building/tatooine/shared_guild_commerce_tatooine_style_01.iff",
          "object/building/general/shared_guild_commerce_general_style_01.iff",
          "object/building/tatooine/shared_guild_theater_tatooine_style_01.iff"],
    ],
    [
        &["object/installation/mining_ore/shared_mining_ore_harvester_style_1.iff",
          "object/installation/mining_gas/shared_mining_gas_harvester_style_1.iff",
          "object/installation/mining_organic/shared_mining_organic_flora_farm.iff"],
        &["object/installation/manufacture/shared_food_factory.iff",
          "object/installation/manufacture/shared_clothing_factory.iff",
          "object/installation/mining_ore/shared_mining_ore_harvester_heavy.iff"],
        &["object/installation/manufacture/shared_structure_factory.iff",
          "object/installation/manufacture/shared_weapon_factory.iff",
          "object/installation/generators/shared_power_generator_fusion_style_1.iff"],
    ],
];

const FACILITIES: [&str; 5] = [
    "object/installation/mining_liquid/shared_mining_liquid_moisture_harvester.iff",
    "object/installation/generators/shared_power_generator_solar_style_1.iff",
    "object/building/tatooine/shared_hospital_tatooine_s02.iff",
    "object/building/general/shared_bunker_small_outpost_01.iff",
    "object/building/tatooine/shared_shuttleport_tatooine.iff",
];

#[derive(Clone, Copy)]
pub(super) struct ModelFit {
    pub offset: Vec3,
    pub scale: f32,
    pub height: f32,
}

fn catalog() -> impl Iterator<Item = (&'static str, BuildingKind, Option<usize>)> {
    [Zone::Residential, Zone::Commercial, Zone::Industrial].into_iter()
        .zip(DISTRICTS.iter())
        .flat_map(|(zone, tiers)| tiers.iter().enumerate().flat_map(move |(tier, templates)| {
            templates.iter().map(move |&template| (template, BuildingKind::District(zone), Some(tier)))
        }))
        .chain(FACILITIES.into_iter().zip(Facility::ALL)
            .map(|(template, facility)| (template, BuildingKind::Facility(facility), None)))
}

struct StreetCharacter {
    model: poc_client::snapshot::native_character::PreparedCharacter,
    clips: Vec<(&'static str, super::driver::WalkSamples)>,
    seated: Option<Vec<Mat4>>,
}

fn street_character(vfs: &mut DiskVfs, template: &str, clips: &[(&'static str,&str)],
    supported: CompressedImageFormats, cancel: &AtomicBool) -> Result<StreetCharacter,String> {
    use poc_client::snapshot::native_character;
    let source = native_character::prepare_creator_template(vfs, template.as_bytes(), &BTreeMap::new(), cancel)?;
    let mut animations = Vec::new();
    let mut seated = None;
    for &(role,path) in clips {
        let file = vfs.read(path.as_bytes(), 8*1024*1024)?;
        if role == super::streets::DRIVER {
            seated = Some(super::driver::palette(&file.bytes, &source.rig, cancel)?);
        } else {
            animations.push((role, super::driver::walk_samples(&file.bytes, &source.rig, cancel)?));
        }
    }
    Ok(StreetCharacter { model: native_character::PreparedCharacter::prepare(source,supported)?, clips: animations, seated })
}

fn street_prop(vfs: &mut DiskVfs, path: &str, supported: CompressedImageFormats, cancel: &AtomicBool)
    -> Result<PreparedNativeWorld,String> {
    use poc_client::snapshot::{native_archive::{NativeAppearance,NativeOccurrence},native_mesh,resolver::Resolution,sha256};
    let mut resolution = Resolution::new_native(vfs,cancel,sha256);
    let key = path.as_bytes().to_vec();
    let mesh = native_mesh::resolve_mesh(&mut resolution,&key)?;
    let occurrence = NativeOccurrence { path: key.clone(), lod:None, interior_id:None, cdf_node:None, door:None,
        cell_index:None, transform:[[1.,0.,0.,0.],[0.,1.,0.,0.],[0.,0.,1.,0.]] };
    PreparedNativeWorld::prepare_backdrop(NativeAppearance {
        lod_initial:Default::default(), child_placements:Default::default(), interior_audio:Default::default(),
        light_appearances:Default::default(),client_lights:Default::default(),cells:None,portals:vec![],
        collisions:vec![], floors:vec![],occurrences:vec![occurrence],meshes:BTreeMap::from([(key,mesh)]),
        dependencies:resolution.dependencies,provenance:resolution.provenance,
    },supported)
}

// The stock XP-38 body uses a colour-bump effect. At municipal scale its
// retail diffuse and transparent windscreen suffice, using one material per group.
type SpeederGroups = Vec<(Vec<Mesh>, Image, bool)>;

fn prepare_xp38(root: &Path, supported: CompressedImageFormats, cancel: &AtomicBool) -> Result<SpeederGroups, String> {
    use poc_client::snapshot::{native_mesh, resolver::Resolution, sha256};
    let recipe: serde_json::Value = serde_json::from_str(include_str!("../../../engine/tools/content/retail-profiles/pre-cu.json"))
        .map_err(|e| e.to_string())?;
    let mut mounts: Vec<(i32, String)> = serde_json::from_value(recipe["mounts"].clone()).map_err(|e| e.to_string())?;
    // Only this model needs Publish 17 on top of the municipal base archives.
    mounts.insert(0, (25, "patch_17_00.tre".into()));
    let mut archive = DiskVfs::archive_recipe_preview(root, &mounts)?;
    let mut resolution = Resolution::new_native(&mut archive, cancel, sha256);
    let mut source = native_mesh::resolve_mesh(&mut resolution, super::streets::XP38.as_bytes())?;
    let mut groups = Vec::new();
    for (index, group) in std::mem::take(&mut source.groups).into_iter().enumerate() {
        let main = source.materials[index].textures.iter().find(|(tag, _)| tag == b"MAIN").map(|(_, path)| path).ok_or("XP-38 lacks its diffuse map")?;
        let glass = main.ends_with(b"windshield.dds");
        groups.push((group.primitives, source.decode_texture(main, true, supported)?, glass));
    }
    Ok(groups)
}

pub(super) fn prepare_building(vfs: &mut DiskVfs, template: &str, kind: BuildingKind, tier: Option<usize>,
    supported: CompressedImageFormats) -> Result<(PreparedNativeWorld, ModelFit), String> {
    // Native detail IDs are archive-specific. Use each constructor's
    // initial range instead of assuming its near mesh has ID zero.
    let mut source = native_archive::prepare(vfs, template.as_bytes(), -1, &AtomicBool::new(false))?;
    source.occurrences.retain(|part| part.cell_index.is_none_or(|cell| cell == 0)
        && part.interior_id.is_none() && part.cdf_node.is_none() && part.door.is_none());
    if source.occurrences.is_empty() { return Err("No exterior meshes.".to_owned()); }
    let (min, max) = poc_client::snapshot::native_world::appearance_bounds(&source)?;
    // Fit the actual rendered exterior. Interior and child collision
    // data uses multiple local frames and is omitted from this view.
    let low = Vec3::from_array(min);
    let high = Vec3::from_array(max);
    let size = high - low;
    let [width, depth] = kind.dimensions();
    let tier_fit = [0.79, 0.90, 1.][tier.unwrap_or(2)];
    let scale = ((width - 1.4) / size.x.max(0.1)).min((depth - 1.4) / size.z.max(0.1)) * tier_fit;
    let offset = -Vec3::new((low.x + high.x) / 2., low.y, (low.z + high.z) / 2.) * scale;
    let model = if template=="object/building/player/city/shared_cityhall_corellia.iff" {
        PreparedNativeWorld::prepare_planner_hall(source,supported)?
    } else {PreparedNativeWorld::prepare_backdrop(source, supported)?};
    Ok((model, ModelFit { offset, scale, height: size.y * scale }))
}

pub struct Prepared {
    portraits: super::preview_mesh::Portraits,
    city_preview_paths: Vec<String>,
    cities: super::city_library::Collections,
    names: Vec<String>,
    archive: DiskVfs,
    speeder: Option<SpeederGroups>,
    characters: Vec<StreetCharacter>,
    sand: Image,
    road: Image,
    models: BTreeMap<String, PreparedNativeWorld>,
    fits: BTreeMap<String, ModelFit>,
}

impl Prepared {
    pub fn load(root: &Path, supported: CompressedImageFormats) -> Result<Self, String> {
        let mut vfs = DiskVfs::retail_preview(root, "pre-cu")?;
        let mut image = |path: &[u8]| {
            let asset = vfs.read(path, 16 * 1024 * 1024)?;
            let mut image = native_texture::decode_dds(&asset.bytes, true, supported)?;
            image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
                address_mode_u: ImageAddressMode::Repeat,
                address_mode_v: ImageAddressMode::Repeat,
                ..ImageSamplerDescriptor::linear()
            });
            Ok::<_, String>(image)
        };
        let sand = image(b"texture/tatt_sand_bumpy.dds")?;
        let road = image(b"texture/rock_tato_road.dds")?;
        let mut models = BTreeMap::new();
        let mut fits = BTreeMap::new();
        let cancel = AtomicBool::new(false);
        for (template, kind, tier) in catalog() {
            let result = prepare_building(&mut vfs, template, kind, tier, supported);
            match result {
                Ok((model, fit)) => {
                    models.insert(template.to_owned(), model);
                    fits.insert(template.to_owned(), fit);
                }
                Err(error) => eprintln!("FRONTIER_ASSET_UNAVAILABLE template={template} {error}"),
            }
        }
        use super::streets::{JAWA,DROID,DRIVER};
        let mut characters = Vec::new();
        for (template, clips) in [
            (JAWA,&[(JAWA,"appearance/animation/jawa_loc_walk.ans"),(DRIVER,"appearance/animation/jawa_idl_sit.ans")][..]),
            (DROID,&[(DROID,"appearance/animation/protocol_droid_loc_walk.ans")][..]),
        ] {
            match street_character(&mut vfs,template,clips,supported,&cancel) {
                Ok(model) => characters.push(model),
                Err(error) => eprintln!("FRONTIER_STREET_ASSET_MISSING {template} {error}"),
            }
        }
        let mut speeder = None;
        for template in super::streets::PROPS {
            if template == super::streets::XP38 {
                match prepare_xp38(root, supported, &cancel) {
                    Ok(groups) => speeder = Some(groups),
                    Err(error) => eprintln!("FRONTIER_STREET_ASSET_MISSING {template} {error}"),
                }
                continue;
            }
            let result = street_prop(&mut vfs, template, supported, &cancel);
            match result {
                Ok(model) => { models.insert(template.to_owned(), model); }
                Err(error) => eprintln!("FRONTIER_STREET_ASSET_MISSING {template} {error}"),
            }
        }
        let cities=super::city_library::load(&mut vfs);
        let mut city_preview_paths = Vec::new();
        for name in ["Mos Eisley · Tatooine", "Bestine · Tatooine"] {
            for path in cities.get(name).into_iter().flatten().take(super::catalog::PAGE) {
                if models.contains_key(path) { continue; }
                let frame = BuildingKind::District(Zone::Commercial);
                match prepare_building(&mut vfs, path, frame, None, supported) {
                    Ok((model, fit)) => {
                        models.insert(path.clone(), model);
                        fits.insert(path.clone(), fit);
                        city_preview_paths.push(path.clone());
                    }
                    Err(error) => eprintln!("FRONTIER_CITY_PREVIEW_UNAVAILABLE {path} {error}"),
                }
            }
        }
        let mut names=vfs.municipal_templates();
        names.extend(city_planner_rules::frontier_city::planner::STRUCTURES.iter().map(|s| s.path.to_owned()));
        names.extend(city_planner_rules::frontier_city::planner::PLANETS.iter().map(|p|format!("object/building/player/city/shared_cityhall_{p}.iff")));
        names.extend(cities.values().flatten().cloned());
        names.sort();names.dedup();
        let portraits = super::preview_mesh::prepare(&mut vfs, &names, &models);
        Ok(Self { portraits, city_preview_paths, cities, names, archive: vfs, sand, road, models, fits, characters, speeder })
    }

    pub fn install(self, world: &mut World) -> Art {
        let mut assets = BTreeMap::new();
        for (template, model) in self.models {
            match poc_client::snapshot::native_world::install_prepared_catalog(world, BTreeMap::from([(template.clone(), model)])) {
                Ok(installed) => assets.extend(installed),
                Err(error) => eprintln!("FRONTIER_ASSET_UNAVAILABLE template={template} {error}"),
            }
        }
        if let Some(groups) = self.speeder {
            let mut prototype = World::new();
            for (meshes, image, glass) in groups {
                let diffuse = world.resource_mut::<Assets<Image>>().add(image);
                let material = world.resource_mut::<Assets<StandardMaterial>>().add(StandardMaterial {
                    base_color_texture: Some(diffuse),
                    alpha_mode: if glass { AlphaMode::Blend } else { AlphaMode::Opaque },
                    perceptual_roughness: if glass { 0.16 } else { 0.5 },
                    ..default()
                });
                for mesh in meshes {
                    let handle = world.resource_mut::<Assets<Mesh>>().add(mesh);
                    prototype.spawn((Mesh3d(handle), MeshMaterial3d(material.clone())));
                }
            }
            assets.insert(super::streets::XP38.to_owned(), world.resource_mut::<Assets<WorldAsset>>().add(WorldAsset::new(prototype)));
        }
        let mut walks = BTreeMap::new();
        for character in self.characters {
            let installed = match character.model.install(world) {
                Ok(model) => model,
                Err(e) => { eprintln!("FRONTIER_STREET_RIG_MISSING {e}"); continue; }
            };
            if let Some(palette) = character.seated {
                match installed.world_asset().and_then(|mut rig| super::driver::bake(world, &mut rig.world, &palette)) {
                    Ok(model) => { assets.insert(super::streets::DRIVER.to_owned(), model); }
                    Err(error) => eprintln!("FRONTIER_STREET_RIG_MISSING driver {error}"),
                }
            }
            for (role,clip) in character.clips {
                match installed.world_asset().and_then(|mut prototype| super::driver::walk_cycle(world,&mut prototype.world,clip)) {
                    Ok(cycle) => { walks.insert(role,cycle); }
                    Err(error) => eprintln!("FRONTIER_STREET_RIG_MISSING walking {role} {error}"),
                }
            }
        }
        println!("FRONTIER_STREET_CATALOG props={} actor_roles={}",
            super::streets::PROPS.iter().filter(|p| assets.contains_key(**p)).count(),
            walks.len()+usize::from(assets.contains_key(super::streets::DRIVER)));
        let mut images = world.resource_mut::<Assets<Image>>();
        let sand = images.add(self.sand);
        let road = images.add(self.road);
        let mut materials = world.resource_mut::<Assets<StandardMaterial>>();
        let finish = |image| StandardMaterial { base_color_texture: Some(image), perceptual_roughness: 0.95, ..default() };
        let sand = materials.add(finish(sand));
        let road = materials.add(finish(road));
        let tint = |materials: &mut Assets<StandardMaterial>, color| materials.add(StandardMaterial {
            base_color: color, alpha_mode: AlphaMode::Blend, unlit: true, ..default()
        });
        let zones = [
            tint(&mut materials, Color::srgba(0.22, 0.78, 0.50, 0.62)),
            tint(&mut materials, Color::srgba(0.23, 0.56, 0.94, 0.62)),
            tint(&mut materials, Color::srgba(0.95, 0.69, 0.26, 0.62)),
        ];
        let isolated = tint(&mut materials, Color::srgba(0.83, 0.24, 0.14, 0.52));
        let gate = tint(&mut materials, Color::srgba(0.24, 0.88, 0.96, 0.64));
        let cursor = tint(&mut materials, Color::srgba(0.95, 0.94, 0.80, 0.28));
        let allowed = tint(&mut materials, Color::srgba(0.28, 0.88, 0.86, 0.50));
        let blocked = tint(&mut materials, Color::srgba(1., 0.26, 0.18, 0.52));
        let clipped = tint(&mut materials, Color::srgba(1., 0.68, 0.16, 0.56));
        let missing = catalog().filter(|(path, ..)| !assets.contains_key(*path)).count();
        let mut per_use = std::collections::HashMap::new();
        let mut featured = Vec::new();
        for (path, kind, _) in catalog().filter(|(path, ..)| assets.contains_key(*path)) {
            let index = per_use.entry(kind).or_insert(0);
            featured.push((*index, super::catalog::template_id(path)));
            *index += 1;
        }
        featured.sort_by_key(|entry| entry.0);
        let ids = featured.into_iter().map(|(_, id)| id).collect();
        world.insert_resource(super::catalog::Library::new(self.names, self.archive, ids, super::city_library::ids(&self.cities), self.portraits, self.city_preview_paths.iter().map(|p| super::catalog::template_id(p))));
        Art { city_preview_paths: self.city_preview_paths, custom: Default::default(), walks, sand, road, zones, isolated, gate, cursor, allowed, blocked, clipped, assets, fits: self.fits, missing }
    }
}

#[derive(Resource)]
pub struct Art {
    city_preview_paths: Vec<String>,
    pub(super) custom: std::collections::HashMap<(u64, BuildingKind), (Handle<WorldAsset>, ModelFit)>,
    pub(super) walks: BTreeMap<&'static str, super::driver::WalkCycle>,
    sand: Handle<StandardMaterial>,
    road: Handle<StandardMaterial>,
    zones: [Handle<StandardMaterial>; 3],
    isolated: Handle<StandardMaterial>,
    gate: Handle<StandardMaterial>,
    cursor: Handle<StandardMaterial>,
    allowed: Handle<StandardMaterial>,
    blocked: Handle<StandardMaterial>,
    clipped: Handle<StandardMaterial>,
    assets: BTreeMap<String, Handle<WorldAsset>>,
    fits: BTreeMap<String, ModelFit>,
    pub missing: usize,
}

fn zone_index(zone: Zone) -> usize {
    match zone { Zone::Residential => 0, Zone::Commercial => 1, Zone::Industrial => 2 }
}

fn point(city: &City, at: Point, rise: f32) -> Vec3 {
    Vec3::new(at.x, city.surface_height(at) + rise, at.z)
}

#[derive(Default)]
struct Surface {
    points: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
    triangles: Vec<u32>,
}

impl Surface {
    fn quad(&mut self, points: [Vec3; 4], texture_scale: f32) {
        let first = self.points.len() as u32;
        self.points.extend(points.map(|point| point.to_array()));
        self.uvs.extend(points.map(|p| [p.x / texture_scale, p.z / texture_scale]));
        self.triangles.extend([first, first + 2, first + 1, first + 1, first + 2, first + 3]);
    }

    fn mesh(self) -> Mesh {
        Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.points)
            .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, self.uvs)
            .with_inserted_indices(Indices::U32(self.triangles))
            .with_computed_normals()
    }

    fn disk(&mut self, city: &City, at: Point, radius: f32, raise: f32, texture_scale: f32) {
        let ring = |index: u8| {
            let angle = std::f32::consts::TAU * f32::from(index) / 16.;
            let (sin, cos) = angle.sin_cos();
            point(city, Point::new(at.x + cos * radius, at.z + sin * radius), raise)
        };
        let centre = point(city, at, raise);
        for i in 0..16 {
            let index = self.points.len() as u32;
            let points = [centre, ring(i + 1), ring(i)];
            self.points.extend(points.map(|p| p.to_array()));
            self.uvs.extend(points.map(|p| [p.x / texture_scale, p.z / texture_scale]));
            self.triangles.extend([index, index + 1, index + 2]);
        }
    }
}

pub fn ground(city: &City, art: &Art, meshes: &mut Assets<Mesh>, commands: &mut Commands) -> Entity {
    let mut surface = Surface::default();
    let width = city.settings.width;
    let stride = u32::from(width) + 1;
    // Share vertex normals across grading cells while retaining the authority's
    // exact triangle diagonal for the road surface and cursor intersection.
    for z in 0..=width {
        for x in 0..=width {
            let east = f32::from(x) * LOT_METRES;
            let south = f32::from(z) * LOT_METRES;
            surface.points.push([east, city.height(x, z) as f32, south]);
            surface.uvs.push([east / 19., south / 19.]);
            if x < width && z < width {
                let a = u32::from(z) * stride + u32::from(x);
                let b = a + 1;
                let c = a + stride;
                surface.triangles.extend([a, c, b, b, c, c + 1]);
            }
        }
    }
    commands.spawn((Mesh3d(meshes.add(surface.mesh())), MeshMaterial3d(art.sand.clone())))
        .with_children(|map| {
            map.spawn((Mesh3d(meshes.add(marker_mesh(city, city.entrance(), 6.))), MeshMaterial3d(art.gate.clone())));
        }).id()
}

fn marker_mesh(city: &City, at: Point, radius: f32) -> Mesh {
    let mut surface = Surface::default();
    surface.disk(city, at, radius, 1.15, 8.);
    surface.mesh()
}

fn outline_mesh(city: &City, footprint: Footprint) -> Mesh {
    let mut surface = Surface::default();
    append_outline(&mut surface, city, footprint);
    surface.mesh()
}

fn append_outline(surface: &mut Surface, city: &City, footprint: Footprint) {
    let corners = footprint.corners().map(Point::vector);
    let centre = (corners[0] + corners[2]) / 2.;
    let inset = corners.map(|corner| corner.lerp(centre, 0.08));
    for i in 0..4 {
        let next = (i + 1) % 4;
        surface.quad([corners[i], corners[next], inset[i], inset[next]]
            .map(|v| point(city, v.into(), 0.85)), 16.);
    }
}

fn road_mesh(city: &City, shape: RoadShape, raise: f32) -> Mesh {
    let mut strip = Surface::default();
    append_road(&mut strip,city,shape,raise);
    strip.mesh()
}

fn append_road(strip: &mut Surface, city:&City, shape:RoadShape,raise:f32) {
    let samples = shape.samples();
    let edges: Vec<_> = samples.iter().enumerate().map(|(index, sample)| {
        let previous = samples[index.saturating_sub(1)];
        let next = samples[(index + 1).min(samples.len() - 1)];
        let direction = (next.vector() - previous.vector()).normalize_or_zero();
        let offset = direction.perp() * ROAD_HALF;
        [sample.vector() + offset, sample.vector() - offset].map(|p| point(city, p.into(), raise))
    }).collect();
    for pair in edges.windows(2) {
        strip.quad([pair[0][0], pair[0][1], pair[1][0], pair[1][1]], 10.);
    }
    // Match the round street ends at the sampled junctions. Keep caps inside
    // the map even when a player drafts an endpoint near the boundary.
    for at in [shape.start, shape.end] {
        if at.x >= ROAD_HALF && at.z >= ROAD_HALF
            && at.x + ROAD_HALF <= city.extent() && at.z + ROAD_HALF <= city.extent()
        {
            strip.disk(city, at, ROAD_HALF, raise, 10.);
        }
    }
}

pub fn roads(city:&City, shapes:&[RoadShape], art:&Art, meshes:&mut Assets<Mesh>, commands:&mut Commands)->Entity {
    let mut surface=Surface::default();
    for &shape in shapes { append_road(&mut surface, city, shape,0.55); }
    commands.spawn((Mesh3d(meshes.add(surface.mesh())),MeshMaterial3d(art.road.clone()),bevy::light::NotShadowCaster)).id()
}

fn model_pose(city: &City, building: Building, fit: ModelFit) -> Transform {
    let pose = building.pose;
    let rotation = Quat::from_rotation_y(-pose.heading.to_radians());
    let (height, offset, scale) = if city.site.is_some() {
        (city.surface_height(pose.at), Vec3::ZERO, 1.)
    } else {
        (
            city.building_height(building.kind, pose) + 0.2,
            fit.offset,
            fit.scale,
        )
    };
    Transform::from_translation(Vec3::new(pose.at.x, height, pose.at.z) + rotation * offset)
        .with_rotation(rotation)
        .with_scale(Vec3::splat(scale))
}

#[derive(Default)]
pub(super) struct GhostCache {
    parts: std::collections::HashMap<AssetId<WorldAsset>, Vec<(Mesh3d, Transform)>>,
}
impl GhostCache {
    fn draw(
        &mut self,
        asset: &Handle<WorldAsset>,
        transform: Transform,
        material: &Handle<StandardMaterial>,
        worlds: &Assets<WorldAsset>,
        parent: Entity,
        commands: &mut Commands,
    ) {
        let Some(source) = worlds.get(asset) else {
            return;
        };
        // Only the active selection and its garden props need retained mesh handles.
        if self.parts.len() >= 4 && !self.parts.contains_key(&asset.id()) {
            self.parts.clear();
        }
        let parts = self.parts.entry(asset.id()).or_insert_with(|| {
            let world = &source.world;
            let Some(mut query) = world.try_query::<(Entity, &Mesh3d)>() else {
                return vec![];
            };
            query
                .iter(world)
                .filter_map(|(entity, mesh)| {
                    let mut node = world.entity(entity);
                    let mut matrix = Mat4::IDENTITY;
                    loop {
                        if node.get::<Visibility>() == Some(&Visibility::Hidden) {
                            return None;
                        }
                        if let Some(t) = node.get::<Transform>() {
                            matrix = t.to_matrix() * matrix;
                        }
                        let Some(parent) = node.get::<ChildOf>() else {
                            break;
                        };
                        node = world.entity(parent.parent());
                    }
                    Some((mesh.clone(), Transform::from_matrix(matrix)))
                })
                .collect()
        });
        let root = commands
            .spawn((ChildOf(parent), transform, Visibility::Inherited))
            .id();
        for (mesh, local) in parts {
            commands.spawn((
                ChildOf(root),
                mesh.clone(),
                *local,
                MeshMaterial3d(material.clone()),
                bevy::light::NotShadowCaster,
            ));
        }
    }
    pub fn building(
        &mut self,
        city: &City,
        building: Building,
        allowed: bool,
        clipping: bool,
        art: &Art,
        worlds: &Assets<WorldAsset>,
        parent: Entity,
        commands: &mut Commands,
    ) {
        let variant = city_planner_rules::frontier_city::mix(city.seed ^ u64::from(building.id));
        let model = match building.appearance {
            Some(id) => art
                .custom
                .get(&(id, building.kind))
                .map(|(asset, fit)| (asset, *fit)),
            None => art.model(building.kind, building.tier.max(1), variant),
        };
        let material = art.preview_color(allowed, clipping);
        if let Some((asset, fit)) = model {
            self.draw(
                asset,
                model_pose(city, building, fit),
                material,
                worlds,
                parent,
                commands,
            );
        } else if building.appearance.is_none()
            && building.kind == BuildingKind::Facility(Facility::Garden)
        {
            for (path, at) in garden_props(building) {
                if let Some(asset) = art.street_asset(path) {
                    self.draw(
                        asset,
                        Transform::from_xyz(at.x, city.surface_height(at), at.z),
                        material,
                        worlds,
                        parent,
                        commands,
                    );
                }
            }
        }
    }
}
fn garden_props(building: Building) -> [(&'static str, Point); 3] {
    use super::streets::{PALM, SHRUB};
    let rotation = Vec2::from_angle(building.pose.heading.to_radians());
    [
        (PALM, Vec2::new(-4., 2.)),
        (SHRUB, Vec2::new(3., -4.)),
        (SHRUB, Vec2::new(5., 4.)),
    ]
    .map(|(path, offset)| {
        (
            path,
            Point::from(building.pose.at.vector() + rotation.rotate(offset)),
        )
    })
}

pub fn building(city: &City, building: Building, online: bool, art: &Art, meshes: &mut Assets<Mesh>, commands: &mut Commands) -> Entity {
    let material = match building.kind {
        BuildingKind::District(zone) => {
            let index = zone_index(zone);
            if online { &art.zones[index] } else { &art.isolated }
        }
        BuildingKind::Facility(_) => if online { &art.gate } else { &art.isolated },
    };
    let variant = city_planner_rules::frontier_city::mix(city.seed ^ u64::from(building.id));
    let model = match building.appearance {
        Some(id) => art.custom.get(&(id, building.kind)).map(|(asset, fit)| (asset, *fit)),
        None => art.model(building.kind, building.tier, variant),
    };
    let mut root = commands.spawn((Transform::default(), Visibility::default()));
    if model.is_none() || !online {
        let mesh = meshes.add(outline_mesh(city, city.structure_footprint(building.kind,building.pose,building.appearance)));
        root.insert((Mesh3d(mesh), MeshMaterial3d(material.clone())));
    }
    let parent = root.id();
    if let Some((asset, fit)) = model {
        commands.spawn((WorldAssetRoot(asset.clone()), model_pose(city,building,fit), ChildOf(parent)));
    }
    if building.appearance.is_none() && building.kind == BuildingKind::Facility(Facility::Garden) {
        for (path, at) in garden_props(building) {
            if let Some(asset) = art.street_asset(path) {
                commands.spawn((WorldAssetRoot(asset.clone()), ChildOf(parent),
                    Transform::from_xyz(at.x, city.surface_height(at), at.z)));
            }
        }
    }
    parent
}

#[derive(Debug)]
pub enum Preview {
    Point(Point),
    Building(BuildingKind, city_planner_rules::frontier_city::plan::Pose),
    Road(RoadShape),
    Brush { zone: Zone, centre: Point, radius: f32, poses: Vec<city_planner_rules::frontier_city::plan::Pose> },
}

fn brush_mesh(city: &City, centre: Point, radius: f32) -> Mesh {
    let mut surface = Surface::default();
    let ring = |step: u8, distance: f32| {
        let angle = std::f32::consts::TAU * f32::from(step) / 48.;
        let (sin, cos) = angle.sin_cos();
        Point::new(centre.x + distance * cos, centre.z + distance * sin)
    };
    for step in 0..48 {
        let points = [ring(step, radius), ring(step + 1, radius),
            ring(step, radius - 1.25), ring(step + 1, radius - 1.25)];
        if points.iter().all(|p| p.inside(city.extent())) {
            surface.quad(points.map(|p| point(city, p, 1.25)), 12.);
        }
    }
    surface.mesh()
}

pub fn preview(city: &City, shape: &Preview, appearance: Option<u64>, allowed: bool, clipping: bool, art: &Art, meshes: &mut Assets<Mesh>, commands: &mut Commands) -> Entity {
    if let Preview::Brush { zone, centre, radius, poses } = shape {
        let ring = meshes.add(brush_mesh(city, *centre, *radius));
        let zone_material = &art.zones[zone_index(*zone)];
        return commands.spawn((Mesh3d(ring), MeshMaterial3d(art.preview_color(allowed, clipping).clone())))
            .with_children(|brush| {
                if !poses.is_empty() {
                    let mut outlines = Surface::default();
                    for &pose in poses {
                        append_outline(&mut outlines, city, BuildingKind::District(*zone).footprint(pose));
                    }
                    brush.spawn((Mesh3d(meshes.add(outlines.mesh())), MeshMaterial3d(zone_material.clone()),
                        bevy::light::NotShadowCaster));
                }
            }).id();
    }
    let (mesh, material) = match shape {
        Preview::Point(p) => (marker_mesh(city, *p, 3.6), &art.cursor),
        Preview::Building(kind, pose) => (outline_mesh(city, city.structure_footprint(*kind,*pose,appearance)), art.preview_color(allowed, clipping)),
        Preview::Road(shape) => (road_mesh(city, *shape, 1.05), art.preview_color(allowed, clipping)),
        Preview::Brush { .. } => unreachable!(),
    };
    commands.spawn((Mesh3d(meshes.add(mesh)), MeshMaterial3d(material.clone()))).id()
}

impl Art {
    pub(super) fn city_previews(&self) -> impl Iterator<Item = (&Handle<WorldAsset>,ModelFit,u64)> {
        self.city_preview_paths.iter().filter_map(|path| Some((
            self.assets.get(path)?, *self.fits.get(path)?, super::catalog::template_id(path))))
    }

    pub(super) fn preview_models(&self, kind: BuildingKind) -> Vec<(usize, &Handle<WorldAsset>, ModelFit, u64)> {
        catalog().filter(|(_, candidate, _)| *candidate == kind).filter_map(|(path, _, tier)| {
            Some((tier.unwrap_or(0) + 1, self.assets.get(path)?, *self.fits.get(path)?, super::catalog::template_id(path)))
        }).collect()
    }

    pub(super) fn model(&self, kind: BuildingKind, tier: u8, variant: u64) -> Option<(&Handle<WorldAsset>, ModelFit)> {
        let find = |template: &str| self.assets.get(template).zip(self.fits.get(template).copied());
        match kind {
            BuildingKind::District(zone) => {
                let templates = DISTRICTS[zone_index(zone)].get(usize::from(tier.checked_sub(1)?))?;
                let start = (variant % templates.len() as u64) as usize;
                templates.iter().cycle().skip(start).take(templates.len()).find_map(|template| find(template))
            }
            BuildingKind::Facility(facility) => {
                let index = Facility::ALL.iter().position(|&entry| entry == facility)?;
                find(FACILITIES.get(index)?)
            }
        }
    }

    pub(super) fn loaded(&self) -> usize { catalog().count() - self.missing }
    pub(super) fn street_asset(&self, path: &str) -> Option<&Handle<WorldAsset>> { self.assets.get(path) }

    fn preview_color(&self, allowed: bool, clipping: bool) -> &Handle<StandardMaterial> {
        if !allowed { &self.blocked }
        else if clipping { &self.clipped }
        else { &self.allowed }
    }
}
