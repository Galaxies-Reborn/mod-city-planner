//! Photograph the local retail catalog once, then select a rectangle in the finished image.
use super::{Session, art::Art};
use bevy::{
    camera::{ClearColorConfig, RenderTarget, ScalingMode, visibility::RenderLayers},
    prelude::*,
    render::{gpu_readback::{Readback, ReadbackComplete}, render_resource::{TextureFormat, TextureUsages}},
};
use city_planner_rules::frontier_city::{Facility, Tool, Zone, plan::BuildingKind};

const LAYER: usize = 27;
const ORIGIN: Vec3 = Vec3::new(-8000., 0., 0.);
const WIDTH: usize = 256;
const HEIGHT: usize = 144;
const COLUMNS: usize = 7;
const CELL_HEIGHT: f32 = 32.;

#[derive(Component)]
pub(super) struct Tile;
#[derive(Component)]
pub(super) struct Pager;
#[derive(Component)]
pub(super) struct Caption;

#[derive(Resource)]
struct Gallery {
    cells: std::collections::HashMap<u64, usize>,
    image: Handle<Image>,
    entries: Vec<(BuildingKind, usize)>,
    stage: Option<Entity>,
}

pub(super) fn install(app: &mut App) {
    app.add_systems(Update, (
        photograph.run_if(resource_exists::<Art>).run_if(not(resource_exists::<Gallery>)),
        inspect.run_if(resource_exists::<Gallery>),
        cards.run_if(resource_exists::<Gallery>),
        select.run_if(resource_exists::<Gallery>),
    ).chain()).add_systems(PostUpdate, isolate.run_if(resource_exists::<Gallery>));
}

fn photograph(mut commands: Commands, art: Res<Art>, mut images: ResMut<Assets<Image>>) {
    let kinds = [Zone::Residential, Zone::Commercial, Zone::Industrial].map(BuildingKind::District)
        .into_iter().chain(Facility::ALL.into_iter().map(BuildingKind::Facility));
    let mut models: Vec<_> = kinds.flat_map(|kind| art.preview_models(kind).into_iter()
        .map(move |(tier, asset, fit, id)| (kind, tier, asset, fit, id))).collect();
    models.extend(art.city_previews().map(|(asset, fit, id)| (BuildingKind::District(Zone::Commercial), 0, asset, fit, id)));
    let rows = models.len().div_ceil(COLUMNS).max(1);
    let mut texture = Image::new_target_texture((COLUMNS * WIDTH) as u32, (rows * HEIGHT) as u32,
        TextureFormat::Rgba8UnormSrgb, None);
    texture.texture_descriptor.usage |= TextureUsages::COPY_SRC;
    let image = images.add(texture);
    let cells=models.iter().enumerate().map(|(cell,(_,_,_,_,id))|(*id,cell)).collect();
    let entries = models.iter().map(|(kind, tier, ..)| (*kind, *tier)).collect();
    if models.is_empty() {
        commands.insert_resource(Gallery { cells, image, entries, stage: None });
        return;
    }
    let stage = commands.spawn((Transform::default(), Visibility::default())).id();
    let view = Transform::from_translation(Vec3::new(26., 24., 42.)).looking_at(Vec3::ZERO, Vec3::Y);
    let cell_width = CELL_HEIGHT * WIDTH as f32 / HEIGHT as f32;
    for (index, (kind, _, asset, fit, _)) in models.into_iter().enumerate() {
        let x = (index % COLUMNS) as f32 + 0.5 - COLUMNS as f32 * 0.5;
        let y = rows as f32 * 0.5 - (index / COLUMNS) as f32 - 0.5;
        let centre = ORIGIN + view.rotation * Vec3::new(x * cell_width, y * CELL_HEIGHT, 0.);
        let [width, depth] = kind.dimensions();
        let scale = CELL_HEIGHT / (width.max(depth) * 0.8 + fit.height * 0.6);
        let at = centre + (fit.offset - Vec3::Y * (0.45 * fit.height)) * scale;
        commands.spawn((WorldAssetRoot(asset.clone()), ChildOf(stage), RenderLayers::layer(LAYER),
            Transform::from_translation(at).with_scale(Vec3::splat(fit.scale * scale))));
    }
    commands.spawn((ChildOf(stage), poc_client::camera::OffscreenCamera, Camera3d::default(),
        Camera { order: -1, clear_color: ClearColorConfig::Custom(Color::srgb(0.065, 0.088, 0.103)), ..default() },
        RenderTarget::Image(image.clone().into()), RenderLayers::layer(LAYER),
        AmbientLight { color: Color::WHITE, brightness: 220., ..default() },
        Projection::Orthographic(OrthographicProjection {
            scaling_mode: ScalingMode::FixedVertical { viewport_height: rows as f32 * CELL_HEIGHT },
            ..OrthographicProjection::default_3d()
        }), Transform { translation: ORIGIN + view.translation, ..view }));
    commands.spawn((ChildOf(stage), DirectionalLight { illuminance: 6500., shadow_maps_enabled: false, ..default() },
        RenderLayers::layer(LAYER), Transform::from_xyz(-4., 9., 6.).looking_at(Vec3::ZERO, Vec3::Y)));
    commands.insert_resource(Gallery { cells, image: image.clone(), entries, stage: Some(stage) });
    let mut last = Vec::new();
    let mut stable = 0;
    commands.spawn((ChildOf(stage), Readback::texture(image))).observe(move |event: On<ReadbackComplete>,
        mut gallery: ResMut<Gallery>, mut commands: Commands| {
        if gallery.stage.is_none() { return; }
        let pixels = &event.data;
        let stride = COLUMNS * WIDTH * 4;
        // Each cell must contain model pixels. A pipeline can still be warming while its neighbors draw.
        if pixels.len() < rows * HEIGHT * stride || !gallery.entries.iter().enumerate().all(|(i, _)| {
            let start = i / COLUMNS * HEIGHT * stride + i % COLUMNS * WIDTH * 4;
            let clear = &pixels[start..start + 4];
            (2..HEIGHT-2).step_by(4).any(|y| (2..WIDTH-2).step_by(4).any(|x| {
                let offset = start + y * stride + x * 4;
                &pixels[offset..offset+4] != clear
            }))
        }) { return; }
        if *pixels != last {
            last.clone_from(pixels);
            stable = 0;
            return;
        }
        stable += 1;
        if stable >= 3 && let Some(stage) = gallery.stage.take() {
            commands.entity(stage).despawn();
            println!("FRONTIER_CITY_GALLERY_READY tiles={}", gallery.entries.len());
        }
    });
}

fn select(
    state: Res<Session>, gallery: Res<Gallery>, mut previous: Local<Option<(Option<BuildingKind>, isize, bool)>>,
    mut tiles: Query<(&mut ImageNode, &mut Node), With<Tile>>,
    mut pagers: Query<&mut Node, (With<Pager>, Without<Tile>)>, mut captions: Query<&mut Text, With<Caption>>,
) {
    let kind = state.active().filter(|_|state.picker.selected.is_none()).and_then(|_| match state.tool {
        Tool::Zone(zone) => Some(BuildingKind::District(zone)),
        Tool::Build(facility) => Some(BuildingKind::Facility(facility)),
        _ => None,
    });
    let selection = (kind, state.preview_page, gallery.stage.is_none());
    if *previous == Some(selection) { return; }
    *previous = Some(selection);
    let mut choices = gallery.entries.iter().enumerate().filter(|(_, (k, tier))| *tier > 0 && Some(*k) == kind);
    let count = choices.clone().count();
    for mut pager in &mut pagers { pager.display = if count > 1 { Display::Flex } else { Display::None }; }
    if count == 0 {
        for (_, mut node) in &mut tiles { node.display = Display::None; }
        return;
    }
    let page = state.preview_page.rem_euclid(count as isize) as usize;
    if let Some((cell, (_, tier))) = choices.nth(page) {
        let corner = Vec2::new((cell % COLUMNS * WIDTH) as f32, (cell / COLUMNS * HEIGHT) as f32);
        for (mut tile, mut node) in &mut tiles {
            tile.image = gallery.image.clone();
            tile.rect = Some(Rect::from_corners(corner, corner + Vec2::new(WIDTH as f32, HEIGHT as f32)));
            node.display = Display::Flex;
        }
        for mut caption in &mut captions {
            caption.0 = if gallery.stage.is_some() { "Loading catalog".into() }
                else { format!("Tier {tier}  ·  {} / {count}", page + 1) };
        }
    }
}

fn isolate(mut commands: Commands, gallery: Res<Gallery>, children: Query<&Children>,
    meshes: Query<(), (With<Mesh3d>, Without<RenderLayers>)>) {
    let Some(stage) = gallery.stage else { return };
    for entity in children.iter_descendants(stage) {
        if meshes.contains(entity) { commands.entity(entity).insert(RenderLayers::layer(LAYER)); }
    }
}

#[derive(Component)]
pub(super) struct Card(pub usize);

fn cards(state: Res<Session>, gallery: Res<Gallery>, lib: Res<super::catalog::Library>,
    mut cards: Query<(&Card, &mut ImageNode, &mut Node)>,
    mut previous: Local<Option<[Option<u64>; super::catalog::PAGE]>>) {
    if !state.picker.open { *previous = None; return; }
    let page = std::array::from_fn(|slot| lib.entry(&state.picker, slot));
    let mut complete = true;
    for (slot, mut image, mut node) in &mut cards {
        let id = page[slot.0];
        let source = id.and_then(|id| {
            if let Some(&cell) = gallery.cells.get(&id) {
                let corner = Vec2::new((cell % COLUMNS * WIDTH) as f32,(cell / COLUMNS * HEIGHT) as f32);
                Some((&gallery.image, Some(Rect::from_corners(corner,corner+Vec2::new(WIDTH as f32,HEIGHT as f32)))))
            } else { lib.portraits.get(&id).map(|image| (image,None)) }
        });
        if let Some((handle,rect))=source {
            if image.image != *handle || image.rect != rect {
                image.image=handle.clone();image.rect=rect;
            }
        } else {
            complete &= id.is_none();
            if image.image != Handle::default() { image.image=Handle::default(); image.rect=None; }
        }
        let display=if id.is_some(){Display::Flex}else{Display::None};
        if node.display!=display{node.display=display;}
        let tint = if source.is_some() {Color::WHITE} else {Color::NONE};
        if image.color != tint {image.color=tint;}
    }
    if complete && previous.as_ref()!=Some(&page) {
        println!("FRONTIER_LIBRARY_PAGE_READY {} cards={}",lib.heading(&state.picker),page.iter().flatten().count());
        *previous=Some(page);
    }
}

#[derive(Component)]
pub(super) struct Inspection;
fn inspect(state:Res<Session>,lib:Res<super::catalog::Library>,mut previews:Query<&mut ImageNode,With<Inspection>>){
    if !state.picker.open {return;}
    let Some(key)=state.picker.inspect else{return;};
    for mut view in &mut previews {
        if let Some((loaded,Some(image)))=&lib.detail && *loaded==key {
            if view.image!=*image {view.image=image.clone();}
            if view.color!=Color::WHITE {view.color=Color::WHITE;}
        } else if view.color!=Color::NONE {view.color=Color::NONE;}
    }
}
